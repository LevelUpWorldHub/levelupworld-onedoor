//! Deliberate failures that exercise the instant self-heal path.
mod common;
use onedoor::pipeline::{self, RunConfig, Status, STEPS};
use onedoor::selfheal::{diagnose, FailureCode, Fix, Gate, StepFailure};

#[test]
fn clean_build_passes_and_runs_each_step_once() {
    let (_r, mut c) = common::ctx();
    let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert_eq!(rep.steps_run, STEPS.iter().map(|s| format!("{s}#1@0")).collect::<Vec<_>>());
    assert!(rep.proposals.is_empty());
}

#[test]
fn missing_source_dry_run_proposes_but_does_not_apply() {
    let (_r, mut c) = common::ctx();
    c.dataset.programs[2].source = "".into(); // deliberate failure: WIC loses its citation
    let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::AwaitingApproval);
    assert_eq!(rep.proposals.len(), 1);
    let p = &rep.proposals[0];
    assert_eq!(p.failure.point, "program:wic.source", "diagnosed at the exact point");
    assert_eq!(p.fix, Fix::QuarantineRecord { kind: "program".into(), id: "wic".into() });
    assert!(rep.applied.is_empty(), "dry run applies nothing");
    assert_eq!(c.dataset.programs.len(), 14);
    assert_eq!(rep.steps_run, vec!["startup#1@0", "validate#1@0"], "stopped at the failing step; later steps never ran");
    assert_eq!(common::kinds(&mut c, "self_heal_proposal").len(), 1);
    assert_eq!(common::kinds(&mut c, "violation").len(), 1);
}

#[test]
fn approved_fix_applies_and_reruns_only_the_failed_step() {
    let (_r, mut c) = common::ctx();
    c.dataset.programs[2].source = "".into();
    let dry = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
    let id = dry.proposals[0].id.clone();
    let mut gate = Gate::dry_run();
    gate.approve(&id, "Mark Yukhimets", "test").unwrap();
    let rep = pipeline::run(&mut c, &gate, RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert_eq!(rep.proposals[0].id, id, "proposal ids are deterministic across runs");
    assert_eq!(rep.steps_run, vec!["startup#1@0", "validate#1@0", "validate#2@0", "ingest#1@0", "link#1@0", "check#1@0", "cases_audit#1@0"]);
    assert_eq!(c.quarantine.len(), 1);
    assert_eq!(c.dataset.programs.len(), 13);
    assert!(c.dataset.confers.iter().all(|e| e.from != "wic" && e.to != "wic"));
    let applied = common::kinds(&mut c, "self_heal_applied");
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0]["pass"], serde_json::json!(true));
    assert!(c.audit.verify_chain().unwrap().ok);
}

#[test]
fn file_backed_approval_gate_round_trip() {
    let (root, mut c) = common::ctx();
    c.dataset.programs[0].income_pct_fpl = Some(9000); // deliberate: impossible threshold
    let dry = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
    assert_eq!(dry.proposals[0].failure.code, FailureCode::BadThreshold);
    let file = root.join("runtime/approvals.json");
    Gate::from_file(file.clone()).approve(&dry.proposals[0].id, "Mark Yukhimets", "cli").unwrap();
    let rep = pipeline::run(&mut c, &Gate::from_file(file), RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
}

#[test]
fn dangling_edge_heals_at_link_without_reingesting() {
    let (_r, mut c) = common::ctx();
    c.dataset.confers.push(onedoor::model::Confers { from: "snap".into(), to: "ghost_program".into(), basis: "x".into(), source: "https://example.gov".into() });
    let dry = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
    assert_eq!(dry.proposals[0].failure.point, "confers:snap->ghost_program");
    assert_eq!(dry.proposals[0].fix, Fix::DropEdge { from: "snap".into(), to: "ghost_program".into() });
    let mut g = Gate::dry_run();
    g.approve(&dry.proposals[0].id, "Mark", "t").unwrap();
    let rep = pipeline::run(&mut c, &g, RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert!(rep.steps_run.contains(&"link#2@0".to_string()));
    assert_eq!(rep.steps_run.iter().filter(|s| s.starts_with("ingest")).count(), 1, "only the failed step reran");
}

#[test]
fn transient_failure_retries_only_that_step() {
    let (_r, mut c) = common::ctx();
    c.inject_transient.insert("ingest".into(), 2);
    let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::Passed);
    assert_eq!(rep.steps_run.iter().filter(|s| s.starts_with("ingest")).cloned().collect::<Vec<_>>(), vec!["ingest#1@0", "ingest#2@0", "ingest#3@0"]);
    assert_eq!(rep.full_reruns, 0);
}

#[test]
fn heal_cap_escalates_to_one_full_rerun_then_stops() {
    let (_r, mut c) = common::ctx();
    c.inject_transient.insert("link".into(), 100); // never heals
    let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig { max_heals_per_step: 3, max_full_reruns: 1 }, STEPS);
    assert_eq!(rep.status, Status::Failed);
    assert_eq!(rep.full_reruns, 1);
    assert_eq!(rep.steps_run.iter().filter(|s| s.starts_with("link")).count(), 8, "4 attempts per run x 2 runs");
    assert!(rep.steps_run.contains(&"startup#1@1".to_string()), "the full rerun starts from the first step");
    assert_eq!(common::kinds(&mut c, "escalation").len(), 2);
}

#[test]
fn escalation_after_cap_can_recover_on_full_rerun() {
    let (_r, mut c) = common::ctx();
    c.inject_transient.insert("check".into(), 5); // 4 failures in run 0, 1 more in run 1, then OK
    let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert_eq!(rep.full_reruns, 1);
}

#[test]
fn tampered_ledger_escalates_to_a_human_and_applies_nothing() {
    let (_r, mut c) = common::ctx();
    assert_eq!(pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS).status, Status::Passed);
    c.audit.raw("MATCH (r:AuditRow {seq: 2}) SET r.pass = false").unwrap();
    let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), STEPS);
    assert_eq!(rep.status, Status::Failed);
    assert_eq!(rep.proposals[0].failure.code, FailureCode::BadSignature);
    assert!(matches!(rep.proposals[0].fix, Fix::Escalate { .. }));
    assert!(rep.applied.is_empty());
}

#[test]
fn diagnosis_is_deterministic_and_minimal() {
    let f = StepFailure::new("cases_audit", "case:ab12.annual_income", FailureCode::UnencryptedSensitive, "plaintext");
    let a = diagnose(&f);
    assert_eq!(a, diagnose(&f));
    assert_eq!(a.fix, Fix::EncryptField { record: "ab12".into(), field: "annual_income".into() });
    let g = StepFailure::new("cases_audit", "case:ab12.consent", FailureCode::MissingConsent, "none");
    assert_eq!(diagnose(&g).fix, Fix::PurgeRecord { id: "ab12".into() });
    assert_ne!(a.id, diagnose(&g).id);
}
