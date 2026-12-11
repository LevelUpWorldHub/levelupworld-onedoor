//! Answer + checker agents over the Relate store, the persistent single-file store, and the release gate.
mod common;
use onedoor::agents;
use onedoor::gate;
use onedoor::model::{Fpl, Profile};
use onedoor::pipeline::{self, RunConfig, Status};
use onedoor::selfheal::Gate;
use proptest::prelude::*;
use serde_json::json;

fn built() -> (std::path::PathBuf, onedoor::pipeline::Ctx) {
    let (r, mut c) = common::ctx();
    assert_eq!(pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), pipeline::STEPS).status, Status::Passed);
    (r, c)
}
fn ids(v: &serde_json::Value, k: &str) -> Vec<String> { v[k].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap().to_string()).collect() }
fn fpl() -> Fpl { Fpl { base: 15960, per_additional_person: 5680, source: String::new() } }

#[test]
fn poverty_guidelines_2026_match_hhs() {
    let f = fpl();
    assert_eq!(f.for_size(1), 15960);
    assert_eq!(f.for_size(4), 33000);
    assert_eq!(f.for_size(8), 55720);
    assert_eq!(f.for_size(9), 61400);
    assert_eq!(f.percent(33000, 4), 100);
}

proptest! {
    #[test]
    fn prop_fpl_percent_is_monotonic(size in 1i64..15, a in 0i64..500_000, b in 0i64..500_000) {
        let f = fpl();
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        prop_assert!(f.percent(lo, size) <= f.percent(hi, size));
        prop_assert!(f.percent(a, size + 1) <= f.percent(a, size));
    }
}

#[test]
fn unlock_paths_find_the_first_door() {
    let (_r, mut c) = built();
    let p = Profile { household_size: 4, annual_income: 60000, state: Some("WA".into()), flags: vec!["child_under_5".into(), "school_age_child".into()] };
    let a = agents::answer(&mut c.graph, &c.dataset.fpl_2026, &p).unwrap();
    assert_eq!(a["fpl_percent"], json!(181));
    assert!(ids(&a, "possible").contains(&"snap".to_string()));
    let unlocked = ids(&a, "unlocked");
    for x in ["lifeline", "liheap", "school_meals"] { assert!(unlocked.contains(&x.to_string()), "{x} in {unlocked:?}"); }
    assert_eq!(a["first_door"][0]["program"], json!("snap"));
    assert_eq!(a["first_door"][0]["opens"], json!(3));
    let lifeline = a["unlocked"].as_array().unwrap().iter().find(|c| c["id"] == json!("lifeline")).unwrap();
    assert_eq!(lifeline["path"], json!(["snap", "lifeline"]));
    assert!(lifeline["path_sources"][0].as_str().unwrap().starts_with("https://www.fcc.gov"));
    let v = agents::check(&mut c.graph, &c.dataset.fpl_2026, &p, &a).unwrap();
    assert_eq!(v["pass"], json!(true), "{v}");
}

#[test]
fn senior_on_low_income_gets_health_and_cash_routes() {
    let (_r, mut c) = built();
    let p = Profile { household_size: 1, annual_income: 12000, state: Some("WA".into()), flags: vec!["age_65_plus".into()] };
    let a = agents::answer(&mut c.graph, &c.dataset.fpl_2026, &p).unwrap();
    let likely = ids(&a, "likely");
    for x in ["snap", "medicaid", "lifeline", "msp", "liheap", "wap"] { assert!(likely.contains(&x.to_string()), "{x} in {likely:?}"); }
    assert!(ids(&a, "possible").contains(&"ssi".to_string()));
    assert!(!likely.contains(&"wic".to_string()), "conditions are respected");
    assert_eq!(ids(&a, "always_available"), vec!["line_211", "line_988"]);
}

#[test]
fn checker_rejects_a_forged_path_and_a_false_income_claim() {
    let (_r, mut c) = built();
    let p = Profile { household_size: 4, annual_income: 60000, state: Some("WA".into()), flags: vec!["child_under_5".into(), "school_age_child".into()] };
    let mut a = agents::answer(&mut c.graph, &c.dataset.fpl_2026, &p).unwrap();
    a["unlocked"].as_array_mut().unwrap().push(json!({"id": "ssi", "path": ["wic", "ssi"]}));
    a["likely"].as_array_mut().unwrap().push(json!({"id": "medicaid", "source": "https://x"}));
    let v = agents::check(&mut c.graph, &c.dataset.fpl_2026, &p, &a).unwrap();
    assert_eq!(v["pass"], json!(false));
    let issues = v["issues"].to_string();
    assert!(issues.contains("wic->ssi") && issues.contains("medicaid"), "{issues}");
}

#[test]
fn full_text_search_finds_programs_by_need() {
    let (_r, mut c) = built();
    let r = agents::search(&mut c.graph, "heating bill").unwrap();
    assert_eq!(r[0]["id"], json!("liheap"));
    let r = agents::search(&mut c.graph, "groceries").unwrap();
    assert!(r.iter().any(|x| x["id"] == json!("snap")));
}

#[test]
fn graph_store_is_a_persistent_single_file_judges_can_open() {
    let (root, c) = built();
    drop(c);
    let f = root.join("store/onedoor.rl");
    assert!(f.is_file(), "single-file store");
    let db = relate::Database::open_read_only(f.to_str().unwrap()).unwrap();
    let mut conn = db.connect().unwrap();
    let n = onedoor::graph::scalar_i64(&mut conn, "MATCH (:Program)-[r:CONFERS]->(:Program) RETURN count(r) AS n", onedoor::graph::p(vec![])).unwrap();
    assert_eq!(n, 19);
    assert!(conn.query("CREATE (:X)").is_err(), "read-only open refuses writes");
}

#[test]
fn rebuild_is_idempotent() {
    let (_r, mut c) = built();
    let before = agents::graph_view(&mut c.graph).unwrap();
    assert_eq!(pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), pipeline::STEPS).status, Status::Passed);
    assert_eq!(agents::graph_view(&mut c.graph).unwrap(), before);
}

#[test]
fn release_gate_is_dry_run_and_refuses_without_approval() {
    let dir = std::env::temp_dir().join(format!("onedoor-gate-{}", hex::encode(onedoor::pqc::random_bytes::<4>())));
    std::fs::create_dir_all(&dir).unwrap();
    let approvals = dir.join("release-approvals.json");
    for a in gate::ACTIONS {
        assert_eq!(gate::release(a, false, &approvals, &dir).unwrap()["mode"], json!("dry-run"));
        assert!(gate::release(a, true, &approvals, &dir).unwrap_err().starts_with("REFUSED"));
    }
    std::fs::write(&approvals, r#"{"approvals":[{"action":"publish-repo","approved_by":"Mark Yukhimets","at":"2026-12-11"}]}"#).unwrap();
    let ok = gate::release("publish-repo", true, &approvals, &dir).unwrap();
    assert_eq!(ok["mode"], json!("approved"));
    assert!(gate::release("devpost-submit", true, &approvals, &dir).is_err(), "approval is per action");
    assert!(gate::release("rm-rf", false, &approvals, &dir).is_err());
}

#[test]
fn api_routes_and_secure_channel() {
    let (_r, mut c) = built();
    let (code, _, v) = onedoor::server::handle(&mut c, "GET", "/api/graph", "");
    assert_eq!(code, 200);
    assert_eq!(v["edges"].as_array().unwrap().len(), 19);
    let (_, _, hello) = onedoor::server::handle(&mut c, "GET", "/api/secure/hello", "");
    let hello: onedoor::transit::ServerHello = serde_json::from_value(hello).unwrap();
    let pinned = c.ring.verifying_key();
    let (sess, req) = onedoor::transit::ClientSession::seal(&hello, &pinned, &json!({"household_size": 1, "annual_income": 10000})).unwrap();
    let (code, _, resp) = onedoor::server::handle(&mut c, "POST", "/api/secure/screen", &serde_json::to_string(&req).unwrap());
    assert_eq!(code, 200);
    let out = sess.open(&serde_json::from_value(resp).unwrap()).unwrap();
    assert_eq!(out["status"], json!(200));
    assert!(out["body"]["likely"].as_array().unwrap().len() >= 4);
    let (code, _, _) = onedoor::server::handle(&mut c, "POST", "/api/secure/screen", r#"{"kem":{"mlkem_ct":"AAAA","x25519_eph":"AAAA"},"body":"AAAA"}"#);
    assert_eq!(code, 400);
    let (code, _, a) = onedoor::server::handle(&mut c, "GET", "/api/audit", "");
    assert_eq!(code, 200);
    assert_eq!(a["chain"]["ok"], json!(true));
}
