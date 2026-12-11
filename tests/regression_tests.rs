//! Regressions from the stress gate (2026-12-10 cycle 2), kept as tests forever.
mod common;
use onedoor::model::Confers;
use onedoor::pipeline::{self, RunConfig, Status, STEPS};
use onedoor::selfheal::{Fix, Gate};
use proptest::prelude::*;

fn edge(from: &str, to: &str) -> Confers { Confers { from: from.into(), to: to.into(), basis: "stress".into(), source: "https://example.gov".into() } }
fn set_threshold(c: &mut onedoor::pipeline::Ctx, id: &str, v: i64) {
    let i = c.dataset.programs.iter().position(|p| p.id == id).unwrap();
    let mut j = serde_json::to_value(&c.dataset.programs[i]).unwrap();
    j["income_pct_fpl"] = serde_json::json!(v);
    c.dataset.programs[i] = serde_json::from_value(j).unwrap();
}
fn out(r: &serde_json::Value) -> serde_json::Value { serde_json::from_str(r["outputs"].as_str().unwrap()).unwrap() }
fn violations_at(c: &mut onedoor::pipeline::Ctx, point: &str) -> usize {
    common::kinds(c, "violation").iter().filter(|r| out(r)["point"] == serde_json::json!(point)).count()
}
/// Drive the heal loop the way the stress harness does: approve each proposal, rerun, until done.
fn heal_until_done(c: &mut onedoor::pipeline::Ctx) -> pipeline::Report {
    let mut g = Gate::dry_run();
    for _ in 0..8 {
        let rep = pipeline::run(c, &g, RunConfig::default(), STEPS);
        if rep.status != Status::AwaitingApproval { return rep; }
        let id = rep.proposals.last().unwrap().id.clone();
        g.approve(&id, "test", "regression").unwrap();
    }
    panic!("heal loop did not converge");
}

#[test]
fn bad_threshold_and_dangling_edge_on_same_node_are_both_reported() {
    let (_r, mut c) = common::ctx();
    let snap_links = c.dataset.confers.iter().filter(|e| e.from == "snap" || e.to == "snap").count();
    let snap_accepts = c.dataset.channels.iter().filter(|ch| ch.accepts.iter().any(|a| a == "snap")).count();
    set_threshold(&mut c, "snap", 9000);
    c.dataset.confers.push(edge("snap", "ghost_program"));
    let rep = heal_until_done(&mut c);
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert_eq!(violations_at(&mut c, "confers:snap->ghost_program"), 1, "the dangling link is reported even though quarantine removed it");
    let drops = common::kinds(&mut c, "quarantine_edge_drop");
    assert_eq!(drops.len(), snap_links + 1 + snap_accepts, "one audit row per dropped link");
    assert_eq!(drops.iter().filter(|r| out(r)["dangling"] == serde_json::json!(true)).count(), 1);
    assert!(c.dataset.confers.iter().all(|e| e.from != "snap" && e.to != "snap"));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 12, .. ProptestConfig::default() })]
    /// For any program and any mix of dangling links touching it, quarantine audits every dropped link and
    /// reports exactly the dangling ones as violations, leaving no link to the quarantined node.
    #[test]
    fn quarantine_never_silently_drops_a_link(pick in 0usize..14, out_dangling in 0usize..3, in_dangling in 0usize..2) {
        let (_r, mut c) = common::ctx();
        let id = c.dataset.programs[pick % c.dataset.programs.len()].id.clone();
        for k in 0..out_dangling { c.dataset.confers.push(edge(&id, &format!("ghost_out_{k}"))); }
        for k in 0..in_dangling { c.dataset.confers.push(edge(&format!("ghost_in_{k}"), &id)); }
        let touching = c.dataset.confers.iter().filter(|e| e.from == id || e.to == id).count()
            + c.dataset.channels.iter().filter(|ch| ch.accepts.iter().any(|a| a == &id)).count();
        c.apply_fix(&Fix::QuarantineRecord { kind: "program".into(), id: id.clone() }).unwrap();
        let drops = common::kinds(&mut c, "quarantine_edge_drop");
        prop_assert_eq!(drops.len(), touching);
        let v = common::kinds(&mut c, "violation");
        prop_assert_eq!(v.len(), out_dangling + in_dangling);
        prop_assert!(v.iter().all(|r| out(r)["code"] == serde_json::json!("DanglingEdge")));
        prop_assert!(c.dataset.confers.iter().all(|e| e.from != id && e.to != id));
        prop_assert!(c.dataset.channels.iter().all(|ch| ch.accepts.iter().all(|a| a != &id)));
    }
}

#[test]
fn transient_ingest_fires_in_the_run_that_reaches_ingest() {
    let (root, paths) = common::fixture();
    let f = root.join("runtime/inject.json");
    std::fs::write(&f, r#"{"ingest":1}"#).unwrap();
    let id = {
        // process 1: a validate failure stops the run before ingest; the ingest injection must NOT be consumed
        let mut c = onedoor::pipeline::Ctx::open(&paths).unwrap();
        c.load_inject_file(f.clone()).unwrap();
        set_threshold(&mut c, "snap", 9000);
        let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
        assert_eq!(rep.status, Status::AwaitingApproval);
        assert!(!rep.steps_run.iter().any(|s| s.starts_with("ingest")));
        rep.proposals[0].id.clone()
    };
    assert_eq!(std::fs::read_to_string(&f).unwrap(), r#"{"ingest":1}"#, "not consumed by a run that never reached ingest");
    // process 2: approved fix, run reaches ingest, the injected transient fires and the retry heals it
    let mut c = onedoor::pipeline::Ctx::open(&paths).unwrap();
    c.load_inject_file(f.clone()).unwrap();
    set_threshold(&mut c, "snap", 9000);
    let mut g = Gate::dry_run();
    g.approve(&id, "test", "regression").unwrap();
    let rep = pipeline::run(&mut c, &g, RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert!(rep.steps_run.contains(&"ingest#1@0".to_string()) && rep.steps_run.contains(&"ingest#2@0".to_string()), "{:?}", rep.steps_run);
    assert!(rep.applied.iter().any(|a| a["fix"] == serde_json::json!("Retry")), "the Retry heal actually ran");
    assert_eq!(std::fs::read_to_string(&f).unwrap(), r#"{"ingest":0}"#);
}
