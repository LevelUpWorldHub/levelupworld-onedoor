//! Instant self-heal protocol.
//!
//! When a step fails: diagnose at the exact failure point, propose the minimal fix,
//! and (only if the fix is approved) apply it and rerun ONLY that step. After
//! `max_heals_per_step` attempts the runner escalates to one full rerun; if that
//! fails too, the pipeline stops and a human is needed. Every attempt is an audit row.
//!
//! Dry run is the default: proposals are recorded, nothing is applied.
use crate::pqc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum FailureCode {
    MissingSource, BadThreshold, UnknownCondition, DanglingEdge, UnencryptedSensitive, PiiNotAllowed,
    MissingConsent, MissingLawfulBasis, RetentionExceeded, BadSignature, CheckerMismatch, KeyMissing, Store, Transient,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct StepFailure {
    pub step: String,
    /// The exact point of error, e.g. `programs[3].source` or `case:abc.annual_income`.
    pub point: String,
    pub code: FailureCode,
    pub detail: String,
}
impl StepFailure {
    pub fn new(step: &str, point: &str, code: FailureCode, detail: impl Into<String>) -> Self {
        StepFailure { step: step.into(), point: point.into(), code, detail: detail.into() }
    }
}
impl std::fmt::Display for StepFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {:?} at {}: {}", self.step, self.code, self.point, self.detail)
    }
}

/// The minimal corrective change for a failure. Each variant touches one record or field.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Fix {
    /// Hold a bad source record out of the graph (kept in the quarantine list for review).
    QuarantineRecord { kind: String, id: String },
    /// Drop one relationship whose endpoint does not exist.
    DropEdge { from: String, to: String },
    /// Encrypt one plaintext sensitive property in place.
    EncryptField { record: String, field: String },
    /// Remove one disallowed field.
    StripField { record: String, field: String },
    /// Delete a record that has no consent / lawful basis or is past retention.
    PurgeRecord { id: String },
    /// Generate missing keys.
    GenerateKeys,
    /// Retry unchanged (transient errors such as a locked store).
    Retry,
    /// No safe automatic fix: escalate to a human.
    Escalate { reason: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Proposal {
    pub id: String,
    pub failure: StepFailure,
    pub diagnosis: String,
    pub fix: Fix,
}

/// Diagnose a failure and propose the minimal fix. Pure and deterministic, so a proposal
/// id from a dry run matches the same failure on the next run (that is what gets approved).
pub fn diagnose(f: &StepFailure) -> Proposal {
    // point format: `<kind>:<id>.<field>` (field optional)
    let rec = f.point.split('.').next().unwrap_or("").to_string();
    let field = f.point.splitn(2, '.').nth(1).unwrap_or("").to_string();
    let kind = rec.split(':').next().unwrap_or("").to_string();
    let id = rec.splitn(2, ':').nth(1).unwrap_or("").to_string();
    let (diagnosis, fix) = match f.code {
        FailureCode::MissingSource | FailureCode::BadThreshold | FailureCode::UnknownCondition =>
            (format!("source record {} fails validation ({}); every fact must be cited and in range", f.point, f.detail),
             Fix::QuarantineRecord { kind, id }),
        FailureCode::DanglingEdge => {
            let mut it = id.split("->");
            let from = it.next().unwrap_or("").to_string();
            let to = it.next().unwrap_or("").to_string();
            (format!("relationship {} points at a node that is not in the graph ({})", f.point, f.detail), Fix::DropEdge { from, to })
        }
        FailureCode::UnencryptedSensitive =>
            (format!("sensitive field {} is stored in plaintext", f.point), Fix::EncryptField { record: id, field }),
        FailureCode::PiiNotAllowed if kind == "program" =>
            (format!("public source record {} carries personal data; hold it out of the graph", f.point), Fix::QuarantineRecord { kind, id }),
        FailureCode::PiiNotAllowed =>
            (format!("field {} is not on the data-minimization allowlist", f.point), Fix::StripField { record: id, field }),
        FailureCode::MissingConsent | FailureCode::MissingLawfulBasis | FailureCode::RetentionExceeded =>
            (format!("record {} cannot be kept: {}", rec, f.detail), Fix::PurgeRecord { id }),
        FailureCode::KeyMissing => ("encryption keys are missing".into(), Fix::GenerateKeys),
        FailureCode::Transient | FailureCode::Store => (format!("transient store error: {}", f.detail), Fix::Retry),
        FailureCode::BadSignature | FailureCode::CheckerMismatch =>
            (format!("integrity failure at {}: {}", f.point, f.detail), Fix::Escalate { reason: "integrity failures need a human".into() }),
    };
    let pid = pqc::sha256_hex(json!({"step": f.step, "point": f.point, "code": f.code, "fix": fix}).to_string().as_bytes())[..16].to_string();
    Proposal { id: pid, failure: f.clone(), diagnosis, fix }
}

/// Approval gate for self-heal fixes and production actions.
#[derive(Clone, Debug, Default)]
pub struct Gate { approved: BTreeSet<String>, file: Option<PathBuf> }

#[derive(Serialize, Deserialize, Default)]
struct ApprovalFile { approvals: Vec<Approval> }
#[derive(Serialize, Deserialize, Clone)]
pub struct Approval { pub id: String, pub approved_by: String, pub note: String }

impl Gate {
    /// Dry run: nothing is approved.
    pub fn dry_run() -> Self { Gate::default() }
    /// Load approvals recorded with `onedoor approve <id> --by <name>`.
    pub fn from_file(path: PathBuf) -> Self {
        let approved = std::fs::read_to_string(&path).ok()
            .and_then(|r| serde_json::from_str::<ApprovalFile>(&r).ok())
            .map(|f| f.approvals.into_iter().map(|a| a.id).collect()).unwrap_or_default();
        Gate { approved, file: Some(path) }
    }
    pub fn is_approved(&self, id: &str) -> bool { self.approved.contains(id) }
    /// Record an approval (in memory, and on disk if this gate is file-backed).
    pub fn approve(&mut self, id: &str, by: &str, note: &str) -> std::io::Result<()> {
        self.approved.insert(id.to_string());
        if let Some(p) = &self.file {
            let mut f: ApprovalFile = std::fs::read_to_string(p).ok().and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
            f.approvals.retain(|a| a.id != id);
            f.approvals.push(Approval { id: id.into(), approved_by: by.into(), note: note.into() });
            if let Some(d) = p.parent() { std::fs::create_dir_all(d)?; }
            std::fs::write(p, serde_json::to_string_pretty(&f).unwrap())?;
        }
        Ok(())
    }
}
