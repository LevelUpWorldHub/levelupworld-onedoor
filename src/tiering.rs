//! Project-based model tiering. Routes come from saver-bot's map for project `relate-onedoor`
//! (config/model-routes.json). Rule: start at the cheapest viable tier; ONLY security-critical,
//! legal-compliance and post-quantum-crypto steps are pinned to the top tier (T2). Every decision is
//! logged as an audit row (kind `model_route`), deduplicated by content hash.
//! OneDoor's own steps are deterministic code and make no model calls; the decision records which tier
//! any model assistance (diagnosis, review) for that step is allowed to use.
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Route { pub task_type: String, pub domain: String, pub tier: String, pub executor: String, pub min_tier: String, pub pinned: i64, pub reason: String }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RouteMap { pub source: String, pub pin_rule: String, pub routes: Vec<Route> }

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Decision { pub task_type: String, pub domain: String, pub tier: String, pub floor: String, pub pinned: bool, pub executor: String, pub fallback: Option<String>, pub reason: String }

fn rank(t: &str) -> u8 { match t { "T0" => 0, "T1" => 1, _ => 2 } }

pub fn required_pin(domain: &str) -> bool { matches!(domain, "pq_crypto" | "security_critical" | "legal_compliance") }

impl RouteMap {
    pub fn load(path: &str) -> Result<Self, String> {
        let m: RouteMap = serde_json::from_str(&std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?).map_err(|e| e.to_string())?;
        for r in &m.routes {
            if required_pin(&r.domain) != (r.pinned == 1) || (r.pinned == 1 && r.tier != "T2") {
                return Err(format!("route {} violates the pin rule", r.task_type));
            }
        }
        Ok(m)
    }
    /// `ollama_ok`: whether a local model endpoint is reachable (OneDoor never probes; callers pass it).
    pub fn route(&self, task_type: &str, ollama_ok: bool) -> Decision {
        let r = self.routes.iter().find(|r| r.task_type == task_type).cloned().unwrap_or_else(|| {
            // unknown task types that sound security/legal fail closed to T2
            let sensitive = ["secur", "crypto", "key", "audit", "gate", "compliance", "legal", "privacy", "consent", "pii"].iter().any(|w| task_type.contains(w));
            Route { task_type: task_type.into(), domain: if sensitive { "security_critical".into() } else { "other".into() }, tier: if sensitive { "T2".into() } else { "T1".into() },
                executor: "llm".into(), min_tier: if sensitive { "T2".into() } else { "T0".into() }, pinned: sensitive as i64, reason: "unmapped task type".into() }
        });
        let pinned = r.pinned == 1;
        let (mut tier, mut fallback) = (r.tier.clone(), None);
        if !pinned && r.executor == "llm" && r.tier == "T0" && !ollama_ok { tier = "T1".into(); fallback = Some("ollama unreachable -> T1".into()); }
        if r.executor == "script" { tier = "T0".into(); }
        if rank(&tier) < rank(&r.min_tier) { tier = r.min_tier.clone(); }
        if pinned { tier = "T2".into(); }
        Decision { task_type: r.task_type, domain: r.domain, tier, floor: r.min_tier, pinned, executor: r.executor, fallback, reason: r.reason }
    }
}

/// Which route governs a pipeline step or a self-heal diagnosis.
pub fn task_for_step(step: &str) -> &'static str {
    match step {
        "startup" => "audit_chain",
        "validate" | "cases_audit" | "api" => "compliance_rules",
        "ingest" | "link" | "check" => "graph_cypher_pipeline",
        _ => "agents_cases_logic",
    }
}
pub fn task_for_heal(step: &str) -> &'static str {
    match step { "startup" | "validate" | "cases_audit" | "api" => "pinned_module_test_fix", _ => "failure_diagnose_fix" }
}
pub fn price(tier: &str) -> f64 { match tier { "T0" => 0.0, "T1" => 1.0, _ => 4.0 } }
pub fn as_json(d: &Decision) -> serde_json::Value { json!(d) }
