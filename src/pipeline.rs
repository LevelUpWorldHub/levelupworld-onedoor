//! Build pipeline with the instant self-heal runner.
use crate::agents;
use crate::audit::{AuditLog, Entry};
use crate::cases::CaseStore;
use crate::compliance::{self, Policy};
use crate::graph;
use crate::model::{Dataset, Profile};
use crate::pqc::KeyRing;
use crate::selfheal::{diagnose, FailureCode, Fix, Gate, Proposal, StepFailure};
use relate::{Connection, Database};
use serde::Serialize;
use serde_json::{json, Value as J};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const STEPS: &[&str] = &["startup", "validate", "ingest", "link", "check", "cases_audit"];

pub struct Ctx {
    pub dataset: Dataset,
    pub policy: Policy,
    pub rules_path: String,
    pub keys_dir: PathBuf,
    pub ring: KeyRing,
    pub audit: AuditLog,
    pub _graph_db: Database,
    pub graph: Connection,
    pub cases: Option<CaseStore>,
    pub quarantine: Vec<J>,
    /// Test hook: number of transient failures to inject per step.
    pub inject_transient: BTreeMap<String, u32>,
    pub now_ms: i64,
    pub router: crate::tiering::RouteMap,
    pub ollama_ok: bool,
}

pub struct Paths { pub routes: String, pub data: String, pub policy: String, pub rules: String, pub graph: String, pub audit: String, pub cases: Option<String>, pub keys_dir: PathBuf }

impl Paths {
    /// Default layout relative to the repo root.
    pub fn repo(root: &str) -> Self {
        Paths {
            routes: format!("{root}/config/model-routes.json"), data: format!("{root}/data/programs.json"), policy: format!("{root}/compliance/policy.json"), rules: format!("{root}/compliance/rules.json"),
            graph: format!("{root}/store/onedoor.rl"), audit: format!("{root}/runtime/audit.rl"), cases: Some(format!("{root}/runtime/cases.rl")),
            keys_dir: PathBuf::from(format!("{root}/keys")),
        }
    }
}

pub fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0) }

impl Ctx {
    pub fn open(paths: &Paths) -> Result<Self, String> {
        for f in [&paths.graph, &paths.audit] {
            if let Some(d) = std::path::Path::new(f).parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
        }
        let ring = KeyRing::load_or_create(&paths.keys_dir).map_err(|e| e.to_string())?;
        let audit = AuditLog::open(&paths.audit, &ring).map_err(|e| e.to_string())?;
        let gdb = graph::open(&paths.graph).map_err(|e| e.to_string())?;
        let graph = gdb.connect().map_err(|e| e.to_string())?;
        let cases = match &paths.cases { Some(c) => Some(CaseStore::open(c, &ring)?), None => None };
        let mut inject_transient = BTreeMap::new();
        // stress-test hook, e.g. ONEDOOR_INJECT_TRANSIENT="link:2,check:5"
        if let Ok(spec) = std::env::var("ONEDOOR_INJECT_TRANSIENT") {
            for part in spec.split(',') { if let Some((s, n)) = part.split_once(':') { inject_transient.insert(s.to_string(), n.parse().unwrap_or(0)); } }
        }
        Ok(Ctx { dataset: Dataset::load(&paths.data)?, policy: Policy::load(&paths.policy)?, rules_path: paths.rules.clone(), keys_dir: paths.keys_dir.clone(),
            ring, audit, _graph_db: gdb, graph, cases, quarantine: vec![], inject_transient, now_ms: now_ms(),
            router: crate::tiering::RouteMap::load(&paths.routes)?, ollama_ok: std::env::var("ONEDOOR_OLLAMA_URL").is_ok() })
    }

    /// Route a task to a model tier and log the decision as a hashed audit row.
    pub fn route(&mut self, task: &str, path: &str) -> crate::tiering::Decision {
        let d = self.router.route(task, self.ollama_ok);
        self.log(Entry::new("model_route", "router", task, path, json!({"task_type": task}), crate::tiering::as_json(&d), true));
        d
    }

    pub fn log(&mut self, e: Entry) -> String {
        match self.audit.record(&self.ring, &e) { Ok(r) => r.hash, Err(err) => format!("audit-write-failed: {err}") }
    }

    pub fn run_step(&mut self, step: &str) -> Result<J, StepFailure> {
        if let Some(n) = self.inject_transient.get_mut(step) {
            if *n > 0 { *n -= 1; return Err(StepFailure::new(step, &format!("store:{step}"), FailureCode::Transient, "injected transient failure (test hook)")); }
        }
        match step {
            "startup" => {
                if !self.keys_dir.join("keys.json").exists() {
                    return Err(StepFailure::new(step, "keys:keys.json", FailureCode::KeyMissing, "no key ring on disk"));
                }
                let rules = compliance::check_rules_map(&self.rules_path)?;
                let chain = self.audit.verify_chain().map_err(|e| StepFailure::new(step, "audit:ledger", FailureCode::Store, e.to_string()))?;
                if !chain.ok {
                    return Err(StepFailure::new(step, "audit:ledger", FailureCode::BadSignature, chain.issues.join("; ")));
                }
                Ok(json!({"rules": rules, "audit_rows_verified": chain.rows}))
            }
            "validate" => compliance::check_dataset(&self.dataset, &self.policy).map(|_| json!({"programs": self.dataset.programs.len(), "confers": self.dataset.confers.len()})),
            "ingest" => agents::ingest(&mut self.graph, &self.dataset),
            "link" => agents::link(&mut self.graph, &self.dataset),
            "check" => {
                let e = |x: relate::Error| StepFailure::new("check", "store:check", FailureCode::Store, x.to_string());
                let np = graph::scalar_i64(&mut self.graph, "MATCH (p:Program) RETURN count(p) AS n", graph::p(vec![])).map_err(e)?;
                let nc = graph::scalar_i64(&mut self.graph, "MATCH ()-[r:CONFERS]->() RETURN count(r) AS n", graph::p(vec![])).map_err(e)?;
                if np != self.dataset.programs.len() as i64 || nc != self.dataset.confers.len() as i64 {
                    return Err(StepFailure::new("check", "graph:counts", FailureCode::CheckerMismatch, format!("graph has {np} programs/{nc} CONFERS, dataset has {}/{}", self.dataset.programs.len(), self.dataset.confers.len())));
                }
                let prof = Profile { household_size: 3, annual_income: 30_000, state: Some("WA".into()), flags: vec!["child_under_5".into()] };
                let ans = agents::answer(&mut self.graph, &self.dataset.fpl_2026, &prof).map_err(e)?;
                let verdict = agents::check(&mut self.graph, &self.dataset.fpl_2026, &prof, &ans).map_err(e)?;
                if verdict["pass"] != json!(true) {
                    return Err(StepFailure::new("check", "answer:smoke", FailureCode::CheckerMismatch, verdict["issues"].to_string()));
                }
                Ok(json!({"programs": np, "confers": nc, "smoke_answer": {"likely": ans["likely"].as_array().map(|a| a.len()), "unlocked": ans["unlocked"].as_array().map(|a| a.len())}, "checker": verdict}))
            }
            "cases_audit" => {
                let Some(cs) = self.cases.as_mut() else { return Ok(json!({"cases": "no case store"})) };
                let all = cs.list().map_err(|e| StepFailure::new(step, "store:cases", FailureCode::Store, e))?;
                for c in &all { compliance::check_case(c, &self.policy, self.now_ms)?; }
                Ok(json!({"cases_checked": all.len()}))
            }
            other => Err(StepFailure::new(other, "pipeline:step", FailureCode::CheckerMismatch, "unknown step")),
        }
    }

    pub fn apply_fix(&mut self, fix: &Fix) -> Result<String, String> {
        match fix {
            Fix::QuarantineRecord { kind, id } if kind == "program" => {
                let Some(pos) = self.dataset.programs.iter().position(|p| &p.id == id) else { return Err(format!("program {id} not found")) };
                let pr = self.dataset.programs.remove(pos);
                let before = self.dataset.confers.len();
                self.dataset.confers.retain(|c| &c.from != id && &c.to != id);
                for ch in &mut self.dataset.channels { ch.accepts.retain(|a| a != id); }
                self.quarantine.push(serde_json::to_value(&pr).unwrap());
                Ok(format!("quarantined program:{id} and {} relationship(s) that referenced it", before - self.dataset.confers.len()))
            }
            Fix::QuarantineRecord { kind, id } if kind == "confers" => {
                let (from, to) = id.split_once("->").ok_or("bad edge id")?;
                self.apply_fix(&Fix::DropEdge { from: from.into(), to: to.into() })
            }
            Fix::QuarantineRecord { kind, .. } => Err(format!("cannot quarantine kind {kind}")),
            Fix::DropEdge { from, to } => {
                let before = self.dataset.confers.len();
                self.dataset.confers.retain(|c| !(&c.from == from && &c.to == to));
                let mut n = before - self.dataset.confers.len();
                for ch in self.dataset.channels.iter_mut().filter(|c| &c.id == from) {
                    let b = ch.accepts.len(); ch.accepts.retain(|a| a != to); n += b - ch.accepts.len();
                }
                if n == 0 { return Err(format!("edge {from}->{to} not found")); }
                Ok(format!("dropped {n} relationship(s) {from}->{to}"))
            }
            Fix::EncryptField { record, field } => self.cases.as_mut().ok_or("no case store")?.encrypt_field(record, field),
            Fix::StripField { record, field } => self.cases.as_mut().ok_or("no case store")?.strip_field(record, field),
            Fix::PurgeRecord { id } => self.cases.as_mut().ok_or("no case store")?.purge(id),
            Fix::GenerateKeys => {
                std::fs::create_dir_all(&self.keys_dir).map_err(|e| e.to_string())?;
                let path = self.keys_dir.join("keys.json");
                // The in-memory ring is already loaded; persist it only if absent.
                if !path.exists() { KeyRing::load_or_create(&self.keys_dir).map_err(|e| e.to_string())?; }
                Ok("generated key ring".into())
            }
            Fix::Retry => Ok("retry (no data changed)".into()),
            Fix::Escalate { reason } => Err(reason.clone()),
        }
    }
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub enum Status { Passed, AwaitingApproval, Failed }

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub status: Status,
    /// every step execution as `step#attempt@run`
    pub steps_run: Vec<String>,
    pub proposals: Vec<Proposal>,
    pub applied: Vec<J>,
    pub full_reruns: u32,
    pub failure: Option<String>,
    pub outputs: BTreeMap<String, J>,
    /// model-tier routing decisions made during the run
    pub routes: Vec<crate::tiering::Decision>,
}

#[derive(Clone, Copy, Debug)]
pub struct RunConfig { pub max_heals_per_step: u32, pub max_full_reruns: u32 }
impl Default for RunConfig { fn default() -> Self { RunConfig { max_heals_per_step: 3, max_full_reruns: 1 } } }

fn is_violation(c: &FailureCode) -> bool {
    matches!(c, FailureCode::UnencryptedSensitive | FailureCode::PiiNotAllowed | FailureCode::MissingConsent | FailureCode::MissingLawfulBasis
        | FailureCode::RetentionExceeded | FailureCode::BadSignature | FailureCode::MissingSource)
}

/// Run steps with instant self-heal. Fixes other than `Retry` are applied only if the gate
/// approves the proposal id; otherwise the run stops in `AwaitingApproval` (dry run).
pub fn run(ctx: &mut Ctx, gate: &Gate, cfg: RunConfig, steps: &[&str]) -> Report {
    let mut rep = Report { status: Status::Passed, steps_run: vec![], proposals: vec![], applied: vec![], full_reruns: 0, failure: None, outputs: BTreeMap::new(), routes: vec![] };
    'full: loop {
        for step in steps {
            let mut heals = 0u32;
            let mut attempt = 0u32;
            loop {
                attempt += 1;
                rep.steps_run.push(format!("{step}#{attempt}@{}", rep.full_reruns));
                if attempt == 1 { let d = ctx.route(crate::tiering::task_for_step(step), &format!("pipeline/{step}")); rep.routes.push(d); }
                let inputs = json!({"step": step, "attempt": attempt, "run": rep.full_reruns});
                match ctx.run_step(step) {
                    Ok(out) => {
                        ctx.log(Entry::new("trajectory", "pipeline", step, &format!("pipeline/{step}"), inputs, out.clone(), true));
                        rep.outputs.insert(step.to_string(), out);
                        break;
                    }
                    Err(f) => {
                        let kind = if is_violation(&f.code) { "violation" } else { "trajectory" };
                        ctx.log(Entry::new(kind, "monitor", step, &format!("pipeline/{step}/{}", f.point), inputs.clone(), serde_json::to_value(&f).unwrap(), false));
                        let prop = diagnose(&f);
                        let d = ctx.route(crate::tiering::task_for_heal(step), &format!("pipeline/{step}/{}/diagnose", f.point)); rep.routes.push(d);
                        ctx.log(Entry::new("self_heal_proposal", "self_heal", step, &format!("pipeline/{step}/{}", f.point), json!({"failure": f}),
                            json!({"proposal_id": prop.id, "diagnosis": prop.diagnosis, "fix": prop.fix}), true));
                        rep.proposals.push(prop.clone());
                        if heals >= cfg.max_heals_per_step {
                            ctx.log(Entry::new("escalation", "self_heal", step, &format!("pipeline/{step}"), inputs, json!({"reason": "heal cap reached", "cap": cfg.max_heals_per_step, "full_reruns": rep.full_reruns}), false));
                            if rep.full_reruns < cfg.max_full_reruns { rep.full_reruns += 1; continue 'full; }
                            rep.status = Status::Failed; rep.failure = Some(format!("{f} (heal cap and full-rerun cap reached)"));
                            return rep;
                        }
                        if let Fix::Escalate { reason } = &prop.fix {
                            ctx.log(Entry::new("escalation", "self_heal", step, &format!("pipeline/{step}/{}", f.point), inputs, json!({"reason": reason}), false));
                            rep.status = Status::Failed; rep.failure = Some(format!("{f}: {reason}"));
                            return rep;
                        }
                        let auto = matches!(prop.fix, Fix::Retry);
                        if !auto && !gate.is_approved(&prop.id) {
                            rep.status = Status::AwaitingApproval;
                            rep.failure = Some(format!("{f}; proposed fix {} awaits approval (onedoor approve {} --by <name>)", prop.id, prop.id));
                            return rep;
                        }
                        let res = ctx.apply_fix(&prop.fix);
                        ctx.log(Entry::new("self_heal_applied", "self_heal", step, &format!("pipeline/{step}/{}", f.point),
                            json!({"proposal_id": prop.id, "fix": prop.fix, "approved": !auto}), json!({"result": res.clone().unwrap_or_else(|e| e)}), res.is_ok()));
                        rep.applied.push(json!({"proposal_id": prop.id, "fix": prop.fix, "result": res.clone().unwrap_or_else(|e| e.clone())}));
                        if let Err(e) = res { rep.status = Status::Failed; rep.failure = Some(format!("fix failed: {e}")); return rep; }
                        heals += 1;
                        // loop: rerun ONLY this step
                    }
                }
            }
        }
        return rep;
    }
}
