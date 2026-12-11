mod common;
use onedoor::audit::{AuditLog, Entry};
use onedoor::pqc::KeyRing;
use serde_json::json;

fn log() -> (KeyRing, AuditLog) {
    let ring = KeyRing::generate();
    let dir = std::env::temp_dir().join(format!("onedoor-audit-{}", hex::encode(onedoor::pqc::random_bytes::<4>())));
    std::fs::create_dir_all(&dir).unwrap();
    let a = AuditLog::open(dir.join("audit.rl").to_str().unwrap(), &ring).unwrap();
    (ring, a)
}
fn e(n: i64) -> Entry { Entry::new("trajectory", "test", "step", "pipeline/step", json!({"n": n}), json!({"ok": true}), true) }

#[test]
fn identical_rows_are_deduplicated_by_content_hash() {
    let (ring, mut a) = log();
    let r1 = a.record(&ring, &e(1)).unwrap();
    let r2 = a.record(&ring, &e(1)).unwrap();
    assert!(r1.new && !r2.new);
    assert_eq!(r1.hash, r2.hash);
    assert_eq!(a.count().unwrap(), 1);
    assert_eq!(a.rows(None, 5).unwrap()[0]["seen"], json!(2));
    a.record(&ring, &e(2)).unwrap();
    assert_eq!(a.count().unwrap(), 2);
}

#[test]
fn chain_and_signatures_verify() {
    let (ring, mut a) = log();
    for n in 0..5 { a.record(&ring, &e(n)).unwrap(); }
    let r = a.verify_chain().unwrap();
    assert!(r.ok, "{:?}", r.issues);
    assert_eq!(r.rows, 5);
}

#[test]
fn tampered_row_content_is_detected() {
    let (ring, mut a) = log();
    for n in 0..3 { a.record(&ring, &e(n)).unwrap(); }
    a.raw("MATCH (r:AuditRow {seq: 2}) SET r.outputs = '{\"ok\":false}'").unwrap();
    let r = a.verify_chain().unwrap();
    assert!(!r.ok);
    assert!(r.issues.iter().any(|i| i.contains("seq 2") && i.contains("content hash")), "{:?}", r.issues);
}

#[test]
fn forged_signature_and_deleted_row_are_detected() {
    let (ring, mut a) = log();
    for n in 0..4 { a.record(&ring, &e(n)).unwrap(); }
    let forged = KeyRing::generate().sign(b"x");
    a.raw(&format!("MATCH (r:AuditRow {{seq: 1}}) SET r.sig_mldsa65 = '{}'", forged.mldsa)).unwrap();
    a.raw("MATCH (r:AuditRow {seq: 3}) DELETE r").unwrap();
    let r = a.verify_chain().unwrap();
    assert!(r.issues.iter().any(|i| i.contains("seq 1") && i.contains("ML-DSA")), "{:?}", r.issues);
    assert!(r.issues.iter().any(|i| i.contains("seq 4") && i.contains("chain break")), "{:?}", r.issues);
}

#[test]
fn ledger_survives_reopen() {
    let ring = KeyRing::generate();
    let dir = std::env::temp_dir().join(format!("onedoor-audit-{}", hex::encode(onedoor::pqc::random_bytes::<4>())));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("audit.rl");
    { let mut a = AuditLog::open(path.to_str().unwrap(), &ring).unwrap(); a.record(&ring, &e(1)).unwrap(); a.record(&ring, &e(2)).unwrap(); }
    let mut a = AuditLog::open(path.to_str().unwrap(), &ring).unwrap();
    a.record(&ring, &e(3)).unwrap();
    let r = a.verify_chain().unwrap();
    assert!(r.ok && r.rows == 3, "{:?}", r);
}

proptest::proptest! {
    #[test]
    fn prop_content_hash_ignores_nothing_but_is_deterministic(n in 0i64..1000, s in "[a-z]{0,12}") {
        let a = Entry::new("trajectory", "x", &s, "p", json!({"n": n}), json!({}), true);
        let b = Entry::new("trajectory", "x", &s, "p", json!({"n": n}), json!({}), true);
        let c = Entry::new("trajectory", "x", &s, "p", json!({"n": n + 1}), json!({}), true);
        proptest::prop_assert_eq!(a.content_hash(), b.content_hash());
        proptest::prop_assert_ne!(a.content_hash(), c.content_hash());
    }
}
