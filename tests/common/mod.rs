#![allow(dead_code)]
use onedoor::pipeline::{Ctx, Paths};
use std::path::PathBuf;

/// A throwaway copy of the repo inputs with fresh stores and keys.
pub fn fixture() -> (PathBuf, Paths) {
    let root = std::env::temp_dir().join(format!("onedoor-test-{}", hex::encode(onedoor::pqc::random_bytes::<6>())));
    for d in ["data", "compliance", "store", "runtime", "keys", "config"] { std::fs::create_dir_all(root.join(d)).unwrap(); }
    let src = env!("CARGO_MANIFEST_DIR");
    for f in ["data/programs.json", "compliance/policy.json", "compliance/rules.json", "config/model-routes.json"] {
        std::fs::copy(format!("{src}/{f}"), root.join(f)).unwrap();
    }
    let paths = Paths::repo(root.to_str().unwrap());
    (root, paths)
}

pub fn ctx() -> (PathBuf, Ctx) {
    let (root, paths) = fixture();
    let c = Ctx::open(&paths).unwrap();
    (root, c)
}

pub fn kinds(c: &mut Ctx, kind: &str) -> Vec<serde_json::Value> { c.audit.rows(Some(kind), 500).unwrap() }
