//! Saved navigator cases (opt-in only). Sensitive properties are AES-256-GCM encrypted
//! with a data key that is wrapped by hybrid ML-KEM-768 + X25519 and stored beside them.
//! Case stores live in `runtime/` (gitignored), never in the repo.
use crate::graph::{self, i, p, s};
use crate::model::Profile;
use crate::pqc::{self, KeyRing, WrappedKey};
use relate::{Connection, Database};
use serde_json::{json, Value as J};

pub struct CaseStore { _db: Database, pub conn: Connection, dek: [u8; 32] }

fn ident(f: &str) -> Result<&str, String> {
    if !f.is_empty() && f.chars().all(|c| c.is_ascii_lowercase() || c == '_') { Ok(f) } else { Err(format!("bad field name {f}")) }
}

impl CaseStore {
    pub fn open(path: &str, ring: &KeyRing) -> Result<Self, String> {
        let db = graph::open(path).map_err(|e| e.to_string())?;
        let mut conn = db.connect().map_err(|e| e.to_string())?;
        let w = graph::rows(&mut conn, "MATCH (k:KeyWrap {id: 'dek-1'}) RETURN k.blob AS blob", p(vec![])).map_err(|e| e.to_string())?;
        let dek = if let Some(r) = w.first() {
            let wk: WrappedKey = serde_json::from_str(r["blob"].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
            pqc::unwrap_key(ring, &wk).map_err(|e| format!("cannot unwrap case data key: {e}"))?
        } else {
            let dek = pqc::random_bytes::<32>();
            let wk = pqc::wrap_key(&ring.public_key(), &dek).map_err(|e| e.to_string())?;
            conn.query_with_params("CREATE (:KeyWrap {id: 'dek-1', alg: 'ML-KEM-768+X25519 -> HKDF-SHA256 -> AES-256-GCM', blob: $b})",
                p(vec![("b", s(&serde_json::to_string(&wk).unwrap()))])).map_err(|e| e.to_string())?;
            dek
        };
        Ok(CaseStore { _db: db, conn, dek })
    }

    pub fn save(&mut self, prof: &Profile, consent: &str, results: &[String], now_ms: i64, retention_days: i64) -> Result<String, String> {
        let id = hex::encode(pqc::random_bytes::<8>());
        let enc = |f: &str, v: String| pqc::encrypt_field(&self.dek, &id, f, &v);
        let q = "CREATE (:Case {id: $id, created_ms: $c, retention_days: $r, lawful_basis: 'consent', consent: $consent, state: $st, \
                 household_size: $hs, annual_income: $inc, flags: $fl, results: $res})";
        self.conn.query_with_params(q, p(vec![("id", s(&id)), ("c", i(now_ms)), ("r", i(retention_days)), ("consent", s(consent)),
            ("st", s(&prof.state.clone().unwrap_or_default())), ("hs", s(&enc("household_size", prof.household_size.to_string()))),
            ("inc", s(&enc("annual_income", prof.annual_income.to_string()))), ("fl", s(&enc("flags", serde_json::to_string(&prof.flags).unwrap()))),
            ("res", s(&results.join(",")))])).map_err(|e| e.to_string())?;
        Ok(id)
    }

    /// Insert a record exactly as given (used by tests to plant deliberate violations).
    pub fn insert_raw(&mut self, props: &J) -> Result<(), String> {
        self.conn.query_with_params("CREATE (c:Case) SET c = $p", p(vec![("p", graph::to_value(props))])).map(|_| ()).map_err(|e| e.to_string())
    }

    pub fn list(&mut self) -> Result<Vec<J>, String> {
        Ok(graph::rows(&mut self.conn, "MATCH (c:Case) RETURN properties(c) AS props ORDER BY c.id", p(vec![])).map_err(|e| e.to_string())?
            .into_iter().map(|r| r["props"].clone()).collect())
    }

    pub fn decrypt(&mut self, id: &str) -> Result<Profile, String> {
        let r = graph::rows(&mut self.conn, "MATCH (c:Case {id: $id}) RETURN c.household_size AS hs, c.annual_income AS inc, c.flags AS fl, c.state AS st",
            p(vec![("id", s(id))])).map_err(|e| e.to_string())?;
        let r = r.first().ok_or("no such case")?;
        let d = |f: &str, k: &str| pqc::decrypt_field(&self.dek, id, f, r[k].as_str().unwrap_or("")).map_err(|e| e.to_string());
        Ok(Profile { household_size: d("household_size", "hs")?.parse().unwrap_or(0), annual_income: d("annual_income", "inc")?.parse().unwrap_or(0),
            state: r["st"].as_str().map(String::from), flags: serde_json::from_str(&d("flags", "fl")?).unwrap_or_default() })
    }

    pub fn encrypt_field(&mut self, id: &str, field: &str) -> Result<String, String> {
        let f = ident(field)?;
        let cur = graph::rows(&mut self.conn, &format!("MATCH (c:Case {{id: $id}}) RETURN c.{f} AS v"), p(vec![("id", s(id))])).map_err(|e| e.to_string())?;
        let v = cur.first().map(|r| r["v"].clone()).unwrap_or(J::Null);
        let plain = match &v { J::String(x) if pqc::is_encrypted(x) => return Ok("already encrypted".into()), J::String(x) => x.clone(), J::Null => return Err("no value".into()), o => o.to_string() };
        let enc = pqc::encrypt_field(&self.dek, id, f, &plain);
        self.conn.query_with_params(&format!("MATCH (c:Case {{id: $id}}) SET c.{f} = $v"), p(vec![("id", s(id)), ("v", s(&enc))])).map_err(|e| e.to_string())?;
        Ok(format!("encrypted case:{id}.{f}"))
    }
    pub fn strip_field(&mut self, id: &str, field: &str) -> Result<String, String> {
        let f = ident(field)?;
        self.conn.query_with_params(&format!("MATCH (c:Case {{id: $id}}) REMOVE c.{f}"), p(vec![("id", s(id))])).map_err(|e| e.to_string())?;
        Ok(format!("removed case:{id}.{f}"))
    }
    pub fn purge(&mut self, id: &str) -> Result<String, String> {
        self.conn.query_with_params("MATCH (c:Case {id: $id}) DETACH DELETE c", p(vec![("id", s(id))])).map_err(|e| e.to_string())?;
        Ok(format!("purged case:{id}"))
    }
    pub fn summary(&mut self) -> Result<J, String> {
        let n = graph::scalar_i64(&mut self.conn, "MATCH (c:Case) RETURN count(c) AS n", p(vec![])).map_err(|e| e.to_string())?;
        Ok(json!({"cases": n}))
    }
}
