//! Monitor / enforcement agent: deliberate violations on writes, scans, API calls and startup.
mod common;
use onedoor::compliance::{self, RulesMap};
use onedoor::model::Profile;
use onedoor::pipeline::{self, now_ms, RunConfig, Status};
use onedoor::selfheal::{FailureCode, Fix, Gate};
use onedoor::server;
use serde_json::json;

const CONSENT: &str = "explicit:mhmda+gdpr_art9:2026-12-10";

fn heal_once(c: &mut onedoor::pipeline::Ctx, steps: &[&str]) -> (onedoor::pipeline::Report, onedoor::pipeline::Report) {
    let dry = pipeline::run(c, &Gate::dry_run(), RunConfig::default(), steps);
    let mut g = Gate::dry_run();
    for p in &dry.proposals { g.approve(&p.id, "Mark Yukhimets", "test").unwrap(); }
    let rep = pipeline::run(c, &g, RunConfig::default(), steps);
    (dry, rep)
}

#[test]
fn plaintext_sensitive_field_is_blocked_then_encrypted_by_approved_fix() {
    let (_r, mut c) = common::ctx();
    let cs = c.cases.as_mut().unwrap();
    let id = cs.save(&Profile { household_size: 3, annual_income: 41000, state: Some("WA".into()), flags: vec!["pregnant".into()] }, CONSENT, &[], now_ms(), 30).unwrap();
    // deliberate violation: someone writes the income back in plaintext
    cs.conn.query(&format!("MATCH (c:Case {{id: '{id}'}}) SET c.annual_income = '41000'")).unwrap();
    let (dry, rep) = heal_once(&mut c, &["cases_audit"]);
    assert_eq!(dry.status, Status::AwaitingApproval);
    assert_eq!(dry.proposals[0].failure.point, format!("case:{id}.annual_income"));
    assert_eq!(dry.proposals[0].fix, Fix::EncryptField { record: id.clone(), field: "annual_income".into() });
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert_eq!(rep.steps_run, vec!["cases_audit#1@0", "cases_audit#2@0"]);
    let back = c.cases.as_mut().unwrap().decrypt(&id).unwrap();
    assert_eq!(back.annual_income, 41000);
    assert_eq!(back.flags, vec!["pregnant".to_string()]);
}

#[test]
fn missing_consent_lawful_basis_and_retention_are_purged_after_approval() {
    let (_r, mut c) = common::ctx();
    let cs = c.cases.as_mut().unwrap();
    let old = now_ms() - 40 * 86_400_000;
    cs.insert_raw(&json!({"id": "noconsent", "created_ms": now_ms(), "retention_days": 30, "lawful_basis": "consent", "consent": "", "state": "WA"})).unwrap();
    cs.insert_raw(&json!({"id": "nobasis", "created_ms": now_ms(), "retention_days": 30, "lawful_basis": "legitimate_interest", "consent": CONSENT, "state": "WA"})).unwrap();
    cs.insert_raw(&json!({"id": "tooold", "created_ms": old, "retention_days": 30, "lawful_basis": "consent", "consent": CONSENT, "state": "WA"})).unwrap();
    let mut codes = vec![];
    for _ in 0..3 {
        let (dry, rep) = heal_once(&mut c, &["cases_audit"]);
        codes.push(dry.proposals[0].failure.code.clone());
        assert!(matches!(dry.proposals[0].fix, Fix::PurgeRecord { .. }));
        assert!(rep.status == Status::Passed || rep.status == Status::AwaitingApproval);
    }
    assert!(codes.contains(&FailureCode::MissingConsent));
    assert!(codes.contains(&FailureCode::MissingLawfulBasis));
    assert!(codes.contains(&FailureCode::RetentionExceeded));
    assert_eq!(c.cases.as_mut().unwrap().list().unwrap().len(), 0);
    assert_eq!(pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), &["cases_audit"]).status, Status::Passed);
}

#[test]
fn pii_outside_allowlist_on_a_case_is_stripped() {
    let (_r, mut c) = common::ctx();
    c.cases.as_mut().unwrap().insert_raw(&json!({"id": "pii1", "created_ms": now_ms(), "retention_days": 30, "lawful_basis": "consent", "consent": CONSENT, "email": "a@b.c"})).unwrap();
    let (dry, rep) = heal_once(&mut c, &["cases_audit"]);
    assert_eq!(dry.proposals[0].fix, Fix::StripField { record: "pii1".into(), field: "email".into() });
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert!(c.cases.as_mut().unwrap().list().unwrap()[0].get("email").is_none());
}

#[test]
fn pii_in_public_dataset_quarantines_the_record() {
    let (_r, mut c) = common::ctx();
    c.dataset.programs[5].extra.insert("email".into(), json!("caseworker@example.org")); // deliberate violation
    let (dry, rep) = heal_once(&mut c, pipeline::STEPS);
    assert_eq!(dry.proposals[0].failure.code, FailureCode::PiiNotAllowed);
    assert_eq!(dry.proposals[0].failure.point, "program:lifeline.email");
    assert_eq!(dry.proposals[0].fix, Fix::QuarantineRecord { kind: "program".into(), id: "lifeline".into() });
    assert_eq!(rep.status, Status::Passed, "{:?}", rep.failure);
    assert!(c.dataset.programs.iter().all(|p| p.id != "lifeline"));
}

#[test]
fn api_blocks_identifiers_unknown_fields_bad_flags_and_unconsented_saves() {
    let (_r, mut c) = common::ctx();
    assert_eq!(pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), pipeline::STEPS).status, Status::Passed);
    let cases = [
        json!({"household_size": 2, "annual_income": 20000, "ssn": "123-45-6789"}),
        json!({"household_size": 2, "annual_income": 20000, "favorite_color": "blue"}),
        json!({"household_size": 2, "annual_income": 20000, "flags": ["hiv_status"]}),
        json!({"household_size": 2, "annual_income": 20000, "save_case": true}),
        json!({"household_size": 0, "annual_income": 20000}),
    ];
    for body in &cases {
        let (code, v) = server::screen(&mut c, body, "test");
        assert_eq!(code, 422, "{body} -> {v}");
        assert_eq!(v["blocked_by"], json!("monitor"));
    }
    let violations = common::kinds(&mut c, "violation");
    assert_eq!(violations.len(), 5);
    assert!(violations.iter().all(|r| !r["inputs"].as_str().unwrap().contains("123-45-6789")), "audit rows never hold raw request data");
}

#[test]
fn consented_save_is_encrypted_at_rest_and_passes_write_check() {
    let (_r, mut c) = common::ctx();
    pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), pipeline::STEPS);
    let (code, v) = server::screen(&mut c, &json!({"household_size": 3, "annual_income": 30000, "state": "WA", "flags": ["pregnant"], "save_case": true, "consent": CONSENT}), "test");
    assert_eq!(code, 200, "{v}");
    let id = v["saved_case"]["id"].as_str().unwrap().to_string();
    let raw = c.cases.as_mut().unwrap().list().unwrap();
    let rec = &raw[0];
    for f in ["household_size", "annual_income", "flags"] { assert!(rec[f].as_str().unwrap().starts_with("enc:v1:"), "{f} must be encrypted"); }
    assert!(!rec.to_string().contains("30000") && !rec.to_string().contains("pregnant"));
    assert!(compliance::check_case(rec, &c.policy, now_ms()).is_ok());
    let writes = common::kinds(&mut c, "trajectory").into_iter().filter(|r| r["step"] == json!("case_write")).count();
    assert_eq!(writes, 1);
    assert_eq!(c.cases.as_mut().unwrap().decrypt(&id).unwrap().annual_income, 30000);
}

#[test]
fn rules_map_is_complete_and_flags_applicability() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/compliance/rules.json");
    assert_eq!(compliance::check_rules_map(path).unwrap(), 18);
    let m: RulesMap = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let st = |id: &str| m.rules.iter().find(|r| r.id == id).unwrap().status.clone();
    assert_eq!(st("wa_mhmda"), "applies");
    assert_eq!(st("us_ftc5"), "applies");
    assert_eq!(st("us_hipaa"), "n/a");
    assert_eq!(st("us_glba"), "n/a");
    assert_eq!(st("wa_biometric"), "n/a");
    assert_eq!(st("us_coppa"), "conditional");
    assert_eq!(st("eu_gdpr_transfers"), "conditional");
    assert!(m.disclaimer.contains("not legal advice"));
}

#[test]
fn broken_rules_map_fails_startup() {
    let (root, mut c) = common::ctx();
    std::fs::write(root.join("compliance/rules.json"), r#"{"disclaimer":"x","verified_on":"x","rules":[{"id":"r","jurisdiction":"x","name":"x","citation":"x","status":"maybe","reason":"","source_url":"http://x"}]}"#).unwrap();
    let rep = pipeline::run(&mut c, &Gate::dry_run(), RunConfig::default(), &["startup"]);
    assert_eq!(rep.status, Status::Failed);
    assert_eq!(rep.proposals[0].failure.point, "rule:r");
}
