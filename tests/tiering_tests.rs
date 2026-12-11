//! Model tiering: cheapest viable tier, top tier only for security / legal / PQC, every decision logged.
mod common;
use onedoor::pipeline::{self, RunConfig, Status};
use onedoor::selfheal::Gate;
use onedoor::tiering::{required_pin, RouteMap};

fn map() -> RouteMap { RouteMap::load(concat!(env!("CARGO_MANIFEST_DIR"), "/config/model-routes.json")).unwrap() }

#[test]
fn pinned_iff_security_legal_or_pqc() {
    let m = map();
    assert_eq!(m.routes.len(), 16);
    for r in &m.routes {
        let d = m.route(&r.task_type, false);
        assert_eq!(d.tier == "T2" && d.pinned, required_pin(&r.domain), "{}", r.task_type);
        if !required_pin(&r.domain) { assert_ne!(d.tier, "T2", "{} must not start at the top tier", r.task_type); }
    }
    for t in ["pqc_primitives", "transit_channel", "audit_chain", "key_management", "compliance_rules", "legal_policy_text"] {
        assert_eq!(m.route(t, true).tier, "T2", "{t}");
    }
}

#[test]
fn cheapest_viable_tier_with_ollama_fallback() {
    let m = map();
    assert_eq!(m.route("test_run", false).tier, "T0", "scripts need no model");
    assert_eq!(m.route("web_ui_edits", true).tier, "T0");
    let d = m.route("web_ui_edits", false);
    assert_eq!(d.tier, "T1");
    assert!(d.fallback.is_some(), "fallback is recorded in the decision");
    assert_eq!(m.route("graph_cypher_pipeline", true).tier, "T1");
    assert_eq!(m.route("unmapped_privacy_thing", true).tier, "T2", "unknown sensitive tasks fail closed");
    assert_eq!(m.route("unmapped_color_tweak", true).tier, "T1");
}

#[test]
fn every_routing_decision_is_a_deduplicated_audit_row() {
    let (_r, mut c) = common::ctx();
    let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), pipeline::STEPS);
    assert_eq!(rep.status, Status::Passed);
    assert_eq!(rep.routes.len(), 6);
    assert_eq!(common::kinds(&mut c, "model_route").len(), 6, "one row per routed step");
    // an identical rerun makes identical decisions: deduplicated by content hash, seen count bumps
    pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), pipeline::STEPS);
    let rows = common::kinds(&mut c, "model_route");
    assert_eq!(rows.len(), 6);
    assert!(rows.iter().all(|r| r["seen"] == serde_json::json!(2)));
    let pinned: Vec<_> = rep.routes.iter().filter(|d| d.tier == "T2").map(|d| d.task_type.clone()).collect();
    assert_eq!(pinned, vec!["audit_chain", "compliance_rules", "compliance_rules"]);
}
