//! Monitor / enforcement agent. Runs on every ingest, write and API call, at startup and in CI.
//! It never fixes anything itself: violations become `StepFailure`s that feed the self-heal
//! protocol, so every fix is diagnosed, proposed and approval-gated.
use crate::model::{Dataset, ALLOWED_FLAGS, KNOWN_CONDITIONS};
use crate::pqc;
use crate::selfheal::{FailureCode as F, StepFailure};
use serde::{Deserialize, Serialize};
use serde_json::Value as J;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Policy {
    pub version: i64,
    pub note: String,
    pub sensitive_fields: Vec<String>,
    pub consumer_health_flags: Vec<String>,
    pub case_allowed_fields: Vec<String>,
    pub api_allowed_fields: Vec<String>,
    pub forbidden_pii: Vec<String>,
    pub dataset_forbidden_fields: Vec<String>,
    pub max_retention_days: i64,
    pub lawful_bases: Vec<String>,
    pub consent_required_terms: Vec<String>,
}
impl Policy {
    pub fn load(path: &str) -> Result<Self, String> {
        serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?).map_err(|e| format!("{path}: {e}"))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub id: String, pub jurisdiction: String, pub name: String, pub citation: String,
    pub status: String, pub reason: String, #[serde(default)] pub controls: Vec<String>, pub source_url: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RulesMap { pub disclaimer: String, pub verified_on: String, pub rules: Vec<Rule> }

/// Startup check: the rules map is well-formed and every rule has a status, reason and source.
pub fn check_rules_map(path: &str) -> Result<usize, StepFailure> {
    let st = "startup";
    let raw = std::fs::read_to_string(path).map_err(|e| StepFailure::new(st, &format!("file:{path}"), F::Store, e.to_string()))?;
    let m: RulesMap = serde_json::from_str(&raw).map_err(|e| StepFailure::new(st, &format!("file:{path}"), F::CheckerMismatch, e.to_string()))?;
    for r in &m.rules {
        if !["applies", "n/a", "conditional"].contains(&r.status.as_str()) || r.reason.trim().is_empty() || !r.source_url.starts_with("https://") {
            return Err(StepFailure::new(st, &format!("rule:{}", r.id), F::CheckerMismatch, "rule needs status applies|n/a|conditional, a reason and an https source"));
        }
    }
    Ok(m.rules.len())
}

/// Ingest-time check of public source data: every fact cited, thresholds in range, no PII.
pub fn check_dataset(d: &Dataset, pol: &Policy) -> Result<(), StepFailure> {
    let st = "validate";
    for pr in &d.programs {
        if !pr.source.starts_with("https://") {
            return Err(StepFailure::new(st, &format!("program:{}.source", pr.id), F::MissingSource, "program has no https source citation"));
        }
        for v in [pr.income_pct_fpl, pr.state_option_pct_fpl].into_iter().flatten() {
            if !(1..=400).contains(&v) {
                return Err(StepFailure::new(st, &format!("program:{}.income_pct_fpl", pr.id), F::BadThreshold, format!("threshold {v}% is outside 1..400")));
            }
        }
        if let Some(c) = pr.conditions.iter().find(|c| !KNOWN_CONDITIONS.contains(&c.as_str())) {
            return Err(StepFailure::new(st, &format!("program:{}.conditions", pr.id), F::UnknownCondition, format!("unknown condition '{c}'")));
        }
        if let Some(k) = pr.extra.keys().find(|k| pol.dataset_forbidden_fields.contains(k)) {
            return Err(StepFailure::new(st, &format!("program:{}.{k}", pr.id), F::PiiNotAllowed, "public dataset must not hold personal data"));
        }
    }
    for c in &d.confers {
        if !c.source.starts_with("https://") {
            return Err(StepFailure::new(st, &format!("confers:{}->{}.source", c.from, c.to), F::MissingSource, "relationship has no https source"));
        }
    }
    Ok(())
}

/// API-call check: only allowlisted fields, no direct identifiers, sane values, consent if saving.
pub fn check_api_request(body: &J, pol: &Policy) -> Result<(), StepFailure> {
    let st = "api";
    let Some(o) = body.as_object() else { return Err(StepFailure::new(st, "request:body", F::PiiNotAllowed, "body must be a JSON object")) };
    for k in o.keys() {
        if pol.forbidden_pii.contains(k) {
            return Err(StepFailure::new(st, &format!("request:body.{k}"), F::PiiNotAllowed, format!("'{k}' is a direct identifier; OneDoor never needs it")));
        }
        if !pol.api_allowed_fields.contains(k) {
            return Err(StepFailure::new(st, &format!("request:body.{k}"), F::PiiNotAllowed, format!("'{k}' is not on the allowlist")));
        }
    }
    let size = o.get("household_size").and_then(|v| v.as_i64()).unwrap_or(0);
    let inc = o.get("annual_income").and_then(|v| v.as_i64()).unwrap_or(-1);
    if !(1..=20).contains(&size) || !(0..=10_000_000).contains(&inc) {
        return Err(StepFailure::new(st, "request:body.household_size", F::BadThreshold, "household_size must be 1..20 and annual_income 0..10,000,000"));
    }
    if let Some(f) = o.get("flags").and_then(|f| f.as_array()).and_then(|a| a.iter().find(|x| !x.as_str().map(|s| ALLOWED_FLAGS.contains(&s)).unwrap_or(false))) {
        return Err(StepFailure::new(st, "request:body.flags", F::PiiNotAllowed, format!("flag {f} is not on the allowlist")));
    }
    if o.get("save_case").and_then(|v| v.as_bool()).unwrap_or(false) {
        let consent = o.get("consent").and_then(|c| c.as_str()).unwrap_or("");
        if !pol.consent_required_terms.iter().all(|t| consent.contains(t.as_str())) {
            return Err(StepFailure::new(st, "request:body.consent", F::MissingConsent, "saving a case needs explicit consent covering MHMDA and GDPR Art. 9"));
        }
    }
    Ok(())
}

/// Write-time / scan check of a stored case record (a JSON object of its properties).
pub fn check_case(rec: &J, pol: &Policy, now_ms: i64) -> Result<(), StepFailure> {
    let st = "cases_audit";
    let id = rec["id"].as_str().unwrap_or("?");
    let o = rec.as_object().cloned().unwrap_or_default();
    for k in o.keys() {
        if !pol.case_allowed_fields.contains(k) {
            return Err(StepFailure::new(st, &format!("case:{id}.{k}"), F::PiiNotAllowed, format!("field '{k}' is not on the case allowlist")));
        }
    }
    for f in &pol.sensitive_fields {
        if let Some(v) = o.get(f) {
            if !v.as_str().map(pqc::is_encrypted).unwrap_or(false) {
                return Err(StepFailure::new(st, &format!("case:{id}.{f}"), F::UnencryptedSensitive, "sensitive field must be AES-256-GCM encrypted"));
            }
        }
    }
    let consent = o.get("consent").and_then(|v| v.as_str()).unwrap_or("");
    if !pol.consent_required_terms.iter().all(|t| consent.contains(t.as_str())) {
        return Err(StepFailure::new(st, &format!("case:{id}.consent"), F::MissingConsent, "no recorded explicit consent"));
    }
    let basis = o.get("lawful_basis").and_then(|v| v.as_str()).unwrap_or("");
    if !pol.lawful_bases.iter().any(|b| b == basis) {
        return Err(StepFailure::new(st, &format!("case:{id}.lawful_basis"), F::MissingLawfulBasis, "no GDPR Art. 6 lawful basis tag"));
    }
    let days = o.get("retention_days").and_then(|v| v.as_i64()).unwrap_or(i64::MAX);
    let created = o.get("created_ms").and_then(|v| v.as_i64()).unwrap_or(0);
    if days > pol.max_retention_days || now_ms - created > days.min(pol.max_retention_days) * 86_400_000 {
        return Err(StepFailure::new(st, &format!("case:{id}.retention_days"), F::RetentionExceeded, format!("past the {}-day retention limit", pol.max_retention_days)));
    }
    Ok(())
}
