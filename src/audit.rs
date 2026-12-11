//! Trajectory / audit ledger: every step is a row in a Relate store (`:AuditRow` nodes),
//! deduplicated by a SHA-256 content hash, hash-chained, and signed with hybrid
//! ML-DSA-65 + Ed25519 signatures.
use crate::graph::{self, i, p, s};
use crate::pqc::{self, HybridSignature, HybridVerifyingKey, KeyRing};
use relate::{Connection, Database};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as J};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    /// trajectory | violation | self_heal_proposal | self_heal_applied | approval | escalation | gate
    pub kind: String,
    pub agent: String,
    pub step: String,
    /// exact path of the work, e.g. `pipeline/validate/programs[3].source`
    pub path: String,
    pub inputs: J,
    pub outputs: J,
    pub pass: bool,
}

impl Entry {
    pub fn new(kind: &str, agent: &str, step: &str, path: &str, inputs: J, outputs: J, pass: bool) -> Self {
        Entry { kind: kind.into(), agent: agent.into(), step: step.into(), path: path.into(), inputs, outputs, pass }
    }
    /// Canonical bytes for the content hash (serde_json maps are sorted: deterministic).
    pub fn canonical(&self) -> String {
        json!({"kind": self.kind, "agent": self.agent, "step": self.step, "path": self.path,
               "inputs": self.inputs, "outputs": self.outputs, "pass": self.pass}).to_string()
    }
    pub fn content_hash(&self) -> String { pqc::sha256_hex(self.canonical().as_bytes()) }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recorded { pub hash: String, pub seq: i64, pub new: bool }

#[derive(Debug, Clone, Serialize)]
pub struct ChainReport { pub rows: usize, pub ok: bool, pub issues: Vec<String> }

pub struct AuditLog { _db: Database, conn: Connection, vk: HybridVerifyingKey, head: (i64, String) }

fn now_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }
fn sign_msg(seq: i64, hash: &str, prev: &str) -> String { format!("onedoor-audit-v1|{seq}|{hash}|{prev}") }

impl AuditLog {
    pub fn open(path: &str, ring: &KeyRing) -> relate::Result<Self> {
        let db = graph::open(path)?;
        let mut conn = db.connect()?;
        conn.query("CREATE INDEX audit_hash IF NOT EXISTS FOR (r:AuditRow) ON (r.hash)")?;
        let head = graph::rows(&mut conn, "MATCH (r:AuditRow) RETURN r.seq AS seq, r.hash AS hash ORDER BY seq DESC LIMIT 1", p(vec![]))?;
        let head = head.first().map(|r| (r["seq"].as_i64().unwrap_or(0), r["hash"].as_str().unwrap_or("").to_string()))
            .unwrap_or((0, "genesis".to_string()));
        Ok(AuditLog { _db: db, conn, vk: ring.verifying_key(), head })
    }

    /// Append a row unless an identical one (same content hash) exists; then only bump `seen`.
    pub fn record(&mut self, ring: &KeyRing, e: &Entry) -> relate::Result<Recorded> {
        let hash = e.content_hash();
        let existing = graph::rows(&mut self.conn, "MATCH (r:AuditRow {hash: $h}) SET r.seen = r.seen + 1 RETURN r.seq AS seq", p(vec![("h", s(&hash))]))?;
        if let Some(r) = existing.first() {
            return Ok(Recorded { hash, seq: r["seq"].as_i64().unwrap_or(0), new: false });
        }
        let seq = self.head.0 + 1;
        let prev = self.head.1.clone();
        let sig: HybridSignature = ring.sign(sign_msg(seq, &hash, &prev).as_bytes());
        self.conn.query_with_params(
            "CREATE (:AuditRow {hash: $hash, seq: $seq, prev_hash: $prev, ts_ms: $ts, kind: $kind, agent: $agent, step: $step, \
             path: $path, inputs: $inputs, outputs: $outputs, pass: $pass, seen: 1, sig_mldsa65: $sd, sig_ed25519: $se})",
            p(vec![("hash", s(&hash)), ("seq", i(seq)), ("prev", s(&prev)), ("ts", i(now_ms())), ("kind", s(&e.kind)),
                   ("agent", s(&e.agent)), ("step", s(&e.step)), ("path", s(&e.path)), ("inputs", s(&e.inputs.to_string())),
                   ("outputs", s(&e.outputs.to_string())), ("pass", relate::Value::Bool(e.pass)),
                   ("sd", s(&sig.mldsa)), ("se", s(&sig.ed25519))]))?;
        self.head = (seq, hash.clone());
        Ok(Recorded { hash, seq, new: true })
    }

    pub fn count(&mut self) -> relate::Result<i64> { graph::scalar_i64(&mut self.conn, "MATCH (r:AuditRow) RETURN count(r) AS n", p(vec![])) }

    pub fn rows(&mut self, kind: Option<&str>, limit: i64) -> relate::Result<Vec<J>> {
        let q = "MATCH (r:AuditRow) WHERE $kind IS NULL OR r.kind = $kind RETURN r.seq AS seq, r.kind AS kind, r.agent AS agent, \
                 r.step AS step, r.path AS path, r.inputs AS inputs, r.outputs AS outputs, r.pass AS pass, r.seen AS seen, r.hash AS hash \
                 ORDER BY seq DESC LIMIT $limit";
        let k = kind.map(s).unwrap_or(relate::Value::Null);
        graph::rows(&mut self.conn, q, p(vec![("kind", k), ("limit", i(limit))]))
    }

    /// Recompute every content hash, check the chain links, and verify both signatures.
    pub fn verify_chain(&mut self) -> relate::Result<ChainReport> {
        let all = graph::rows(&mut self.conn, "MATCH (r:AuditRow) RETURN r.seq AS seq, r.hash AS hash, r.prev_hash AS prev, r.kind AS kind, \
            r.agent AS agent, r.step AS step, r.path AS path, r.inputs AS inputs, r.outputs AS outputs, r.pass AS pass, \
            r.sig_mldsa65 AS sd, r.sig_ed25519 AS se ORDER BY seq", p(vec![]))?;
        let mut issues = vec![];
        let mut prev = "genesis".to_string();
        for r in &all {
            let seq = r["seq"].as_i64().unwrap_or(-1);
            let parse = |k: &str| serde_json::from_str::<J>(r[k].as_str().unwrap_or("null")).unwrap_or(J::Null);
            let e = Entry::new(r["kind"].as_str().unwrap_or(""), r["agent"].as_str().unwrap_or(""), r["step"].as_str().unwrap_or(""),
                r["path"].as_str().unwrap_or(""), parse("inputs"), parse("outputs"), r["pass"].as_bool().unwrap_or(false));
            let stored = r["hash"].as_str().unwrap_or("");
            if e.content_hash() != stored { issues.push(format!("seq {seq}: content hash mismatch (row was modified)")); }
            let stored_prev = r["prev"].as_str().unwrap_or("");
            if stored_prev != prev { issues.push(format!("seq {seq}: chain break (prev_hash does not match row {})", seq - 1)); }
            let sig = HybridSignature { mldsa: r["sd"].as_str().unwrap_or("").into(), ed25519: r["se"].as_str().unwrap_or("").into() };
            if let Err(err) = pqc::verify(&self.vk, sign_msg(seq, stored, stored_prev).as_bytes(), &sig) {
                issues.push(format!("seq {seq}: {err}"));
            }
            prev = stored.to_string();
        }
        Ok(ChainReport { rows: all.len(), ok: issues.is_empty(), issues })
    }

    /// Test helper / red-team hook: run raw Cypher against the ledger (used to simulate tampering).
    pub fn raw(&mut self, cypher: &str) -> relate::Result<()> { self.conn.query(cypher).map(|_| ()) }
}
