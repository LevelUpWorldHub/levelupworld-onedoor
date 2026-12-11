//! Thin helpers over the embedded Relate engine (crate `relate` 1.6.0).
use relate::{Connection, Database, Value};
use serde_json::{json, Map, Value as J};
use std::collections::BTreeMap;
use std::sync::Arc;

pub type Params = BTreeMap<String, Value>;

pub fn open(path: &str) -> relate::Result<Database> { Database::open(path) }

pub fn p(pairs: Vec<(&str, Value)>) -> Params { pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect() }
pub fn s(v: &str) -> Value { Value::String(v.into()) }
pub fn i(v: i64) -> Value { Value::Int(v) }
pub fn strs(v: &[String]) -> Value { Value::List(Arc::new(v.iter().map(|x| s(x)).collect())) }

/// serde_json -> Relate parameter value.
pub fn to_value(j: &J) -> Value {
    match j {
        J::Null => Value::Null,
        J::Bool(b) => Value::Bool(*b),
        J::Number(n) => n.as_i64().map(Value::Int).unwrap_or_else(|| Value::Float(n.as_f64().unwrap_or(0.0))),
        J::String(x) => s(x),
        J::Array(a) => Value::List(Arc::new(a.iter().map(to_value).collect())),
        J::Object(o) => Value::Map(Arc::new(o.iter().map(|(k, v)| (k.clone(), to_value(v))).collect())),
    }
}

/// Relate result cell -> serde_json (scalars, lists, maps; other types become strings).
pub fn to_json(v: &Value) -> J {
    match v {
        Value::Null => J::Null,
        Value::Bool(b) => J::Bool(*b),
        Value::Int(n) => json!(n),
        Value::Float(f) => json!(f),
        Value::String(x) => J::String(x.to_string()),
        Value::List(l) => J::Array(l.iter().map(to_json).collect()),
        Value::Map(m) => J::Object(m.iter().map(|(k, v)| (k.clone(), to_json(v))).collect::<Map<_, _>>()),
        other => J::String(format!("{other:?}")),
    }
}

/// Run a statement and return rows as JSON objects keyed by column.
pub fn rows(conn: &mut Connection, cypher: &str, params: Params) -> relate::Result<Vec<J>> {
    let r = conn.query_with_params(cypher, params)?;
    let cols = r.header.columns.clone();
    Ok(r.rows.iter().map(|row| {
        let mut m = Map::new();
        for (c, v) in cols.iter().zip(row.iter()) { m.insert(c.clone(), to_json(v)); }
        J::Object(m)
    }).collect())
}

pub fn scalar_i64(conn: &mut Connection, cypher: &str, params: Params) -> relate::Result<i64> {
    let r = conn.query_with_params(cypher, params)?;
    Ok(r.rows.first().and_then(|row| row.first()).and_then(|v| v.as_int()).unwrap_or(0))
}
